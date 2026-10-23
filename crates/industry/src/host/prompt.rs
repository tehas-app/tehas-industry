//! How `init` asks a person: on the terminal, or not at all for a preseeded
//! run, which then says what it waits for instead.

use std::io::{BufRead, Write};

pub trait Prompt {
    /// A plain answer; an empty one takes `default`.
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, String>;
    /// A secret, not shown as it is typed.
    fn hidden(&mut self, question: &str) -> Result<String, String>;
    /// Show `message` and wait until the person says to go on.
    fn wait(&mut self, message: &str) -> Result<(), String>;
}

/// The terminal `init` runs on, which over `bootstrap` is the laptop's.
pub struct Terminal;

impl Prompt for Terminal {
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, String> {
        match default {
            Some(d) => eprint!("{question} [{d}]: "),
            None => eprint!("{question}: "),
        }
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        let answer = answer.trim();
        match (answer.is_empty(), default) {
            (true, Some(d)) => Ok(d.to_owned()),
            (true, None) => Err(format!("no answer: {question}")),
            (false, _) => Ok(answer.to_owned()),
        }
    }

    fn hidden(&mut self, question: &str) -> Result<String, String> {
        let answer =
            rpassword::prompt_password(format!("{question}: ")).map_err(|e| e.to_string())?;
        let answer = answer.trim().to_owned();
        if answer.is_empty() {
            return Err(format!("no answer: {question}"));
        }
        Ok(answer)
    }

    fn wait(&mut self, message: &str) -> Result<(), String> {
        eprintln!("{message}");
        eprint!("Press Enter when it is done. ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// A preseeded run: every question is refused, so init records what it
/// waits for.
pub struct Never;

impl Prompt for Never {
    fn line(&mut self, question: &str, _: Option<&str>) -> Result<String, String> {
        Err(format!("needs an answer: {question}"))
    }

    fn hidden(&mut self, question: &str) -> Result<String, String> {
        Err(format!("needs an answer: {question}"))
    }

    fn wait(&mut self, message: &str) -> Result<(), String> {
        Err(message.to_owned())
    }
}
