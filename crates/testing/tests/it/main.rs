//! testing's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod caddy;
mod fake_host;
mod group;
mod node;
mod one_of_each;
#[cfg(feature = "fakes")]
mod port;
#[cfg(feature = "read-scenes")]
mod read_scenes;
#[cfg(feature = "schema")]
mod schema;
mod test_dir;
mod workflows;
mod workspace_members;
mod write_exe;
