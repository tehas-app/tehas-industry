//! testing's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod browser;
mod fake_github;
mod fake_host;
mod free_port;
mod one_of_each;
mod released;
mod test_dir;
mod workspace_members;
mod write_exe;
