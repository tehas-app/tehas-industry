//! The messages' file. The rules are in the crate messages: this keeps what
//! was put and what became of it, each change in one transaction.
//!
//! `store` is the file and what can be done with it.
//!
//! `lock` lets one process alone write to the code host.
//!
//! `rows` is how a value stands in a column.

mod error;
mod lock;
mod rows;
mod store;

pub use error::Error;
pub use lock::Lock;
pub use store::{
    Errand, Fate, Message, Notice, NoticeNo, Placed, Pressed, Rows, Store, Told, WriteNo, Writing,
};
