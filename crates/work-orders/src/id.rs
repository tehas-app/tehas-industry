//! What names a work order: its id, or its short form for people.

use std::fmt;
use std::str::FromStr;

use tehas_ports::{NotValid, WorkOrderId};

/// The letters before a work order's number, picked once by the people of an
/// industry: 2 to 5 capital letters, A to Z.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Prefix(String);

impl Prefix {
    /// The prefix, if it keeps the rule.
    pub fn new(text: &str) -> Result<Prefix, NotValid> {
        if (2..=5).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_uppercase()) {
            Ok(Prefix(text.to_owned()))
        } else {
            Err(NotValid {
                what: "work order prefix",
            })
        }
    }

    /// The letters.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A work order's short form, as people write it: `TA-1042`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Short {
    /// The industry's letters.
    pub prefix: Prefix,
    /// The number, from 1.
    pub number: u64,
}

impl fmt::Display for Short {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.prefix, self.number)
    }
}

impl FromStr for Short {
    type Err = NotValid;

    /// One text for each number: no leading zero, no sign and no small
    /// letters, so two texts never name one work order.
    fn from_str(text: &str) -> Result<Short, NotValid> {
        let wrong = NotValid {
            what: "work order number",
        };
        let (prefix, digits) = text.split_once('-').ok_or(wrong)?;
        let prefix = Prefix::new(prefix)?;
        if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(wrong);
        }
        let number = digits.parse().map_err(|_| wrong)?;
        Ok(Short { prefix, number })
    }
}

/// A work order as a person or a program names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Name {
    /// By its id.
    Id(WorkOrderId),
    /// By its short form.
    Short(Short),
}

impl FromStr for Name {
    type Err = NotValid;

    fn from_str(text: &str) -> Result<Name, NotValid> {
        match WorkOrderId::new(text) {
            Ok(id) => Ok(Name::Id(id)),
            Err(_) => text.parse().map(Name::Short),
        }
    }
}
