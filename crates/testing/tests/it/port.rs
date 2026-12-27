//! A held port is a program's to listen on, and nobody else's.

use std::net::{TcpListener, TcpStream};

use testing::Port;

/// One program after the other listens on it, and while none does nobody
/// answers there.
#[test]
fn a_program_listens_on_a_held_port_and_listens_again() {
    let port = Port::hold();
    for _ in 0..3 {
        assert!(TcpStream::connect(port.at()).is_err());
        let program = TcpListener::bind(port.at()).unwrap();
        let asked = TcpStream::connect(port.at()).unwrap();
        let (_answered, from) = program.accept().unwrap();
        assert_eq!(from, asked.local_addr().unwrap());
        assert!(TcpListener::bind(port.at()).is_err(), "one at a time");
    }
}

/// Whoever asks for any free port gets another one, however often they ask.
#[test]
fn a_held_port_is_given_to_nobody_else() {
    let port = Port::hold();
    let other = Port::hold();
    assert_ne!(port.number(), other.number());
    for _ in 0..20_000 {
        let any = TcpListener::bind("127.0.0.1:0").unwrap();
        assert_ne!(any.local_addr().unwrap(), port.at());
    }
}
