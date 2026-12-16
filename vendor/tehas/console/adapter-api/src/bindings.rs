//! The Rust side of `api/adapter`, the world `adapter`, as wasmtime
//! generates it: one set of bindings for the whole world. The shim calls
//! its exports; `http`'s gate answers its import `http`, `blobs::Files`
//! its import `blobs`, and the adapter host's own side of the other
//! imports joins with it.
//! The path is `host-wit`, the copy the build recipe makes of `api/adapter`
//! with the naming of the instance (`site`'s `configure-instance`, with its
//! `instance-words`) taken back out of it: wasmtime looks every export of
//! a world's interface up when it makes the instance, so typed bindings
//! read through the naming would refuse a component built before that
//! export existed. The host is therefore the world as it stood before the
//! naming; the naming itself is called raw and untyped from the shim
//! (`shim::Adapter::name_repository`), where its absence is a clean
//! non-naming and never a hold.

wasmtime::component::bindgen!({
    // Made by `build.rs` from `../../api/adapter`. The recipe names the
    // files it writes here, so a tree that comes without them calls the
    // recipe back to make them before this macro reads them
    // (tehas-app/tehas-factory#4940).
    path: "host-wit",
    world: "adapter",
    // The laws compare answers.
    additional_derives: [PartialEq],
});
