//! Who a manager is, and the numbers of what the caller keeps.

use std::num::NonZeroU64;

use messages::{FactoryName, Id, Login, TicketRef};
use queue::login::is_login;

/// Whether `login` is a person's. This is the one place that says who counts
/// as a person: an app does not. Two logins compare equal when one is a
/// person's and the other an app's of the same name, so equality alone never
/// says that a person acted. The caller gives an app its whole login, with
/// the `[bot]` that some answers of the code host leave out.
pub fn is_person(login: &Login) -> bool {
    is_login(login.as_str())
}

/// A manager of the industry. It is a seat and never a session: it stays the
/// same when a session starts again.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Manager {
    /// The project manager of this factory.
    Project(FactoryName),
    /// The one program manager of the industry.
    Program,
}

/// A number the store gives, never zero and never given twice.
macro_rules! number {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(NonZeroU64);

        impl $name {
            /// The number, or None for 0.
            pub fn new(n: u64) -> Option<Self> {
                NonZeroU64::new(n).map(Self)
            }

            pub fn get(self) -> u64 {
                self.0.get()
            }
        }
    };
}

number!(
    /// A record's number. A later record has a higher one.
    RecordNo
);
number!(
    /// The number of a matter, one thing a manager wants to do.
    MatterNo
);
number!(
    /// The number of a question to a person.
    QuestionNo
);

/// What a question is about. The store takes each value once, ever, so the
/// same thing is never asked twice.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum About {
    /// A manager proposes something.
    Matter(MatterNo),
    /// No manager answered this request in time.
    Overdue(Id),
    /// The cycle on the ticket `by` refused what the record told it.
    Refused { by: TicketRef, record: RecordNo },
    /// The talk about this message went on for too many rounds.
    Rounds(Id),
}
