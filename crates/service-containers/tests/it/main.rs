//! service-containers' integration tests, one binary: each file here is a
//! module. A test file of its own would link a program of its own, with
//! every dependency in it again.

// provision's fake host, shared by path: its `Runner` is provision's trait,
// which testing cannot name.
#[path = "../../../provision/tests/it/common/mod.rs"]
mod common;

mod concierge;
mod names;
mod obeya;
mod wizard;
mod workshop;
