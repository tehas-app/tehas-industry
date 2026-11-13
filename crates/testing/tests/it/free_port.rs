//! `free_port` names a port a program can listen on at once.

use testing::free_port;

/// Another process can take the port between `free_port` and the bind, as its
/// doc says, so the test tries a few fresh ports, as a server start does.
#[test]
fn a_free_port_can_be_bound() {
    let bound = (0..5).any(|_| {
        let port = free_port();
        assert_ne!(port, 0);
        std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
    });
    assert!(bound, "none of five free ports could be bound");
}
