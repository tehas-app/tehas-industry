//! A client of a factory's read interface, the plain JSON it answers over
//! HTTPS on a port of its own.

mod client;

pub use client::{Ask, Client, Failure, Pin, Said};
