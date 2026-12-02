//! wizard's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod common;

mod browser;
mod checkout;
mod config;
mod decide;
mod issues;
mod memory;
mod pages;
mod read;
mod routes;
mod secrets;
mod store;
mod token;
mod turn;
mod web;
