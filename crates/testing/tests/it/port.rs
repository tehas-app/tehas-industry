//! A held port is a program's to listen on, and nobody else's.

use std::net::{TcpListener, TcpStream};

use testing::{Door, Port};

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

/// A stand-in opens and shuts its own port. While it is shut a connection is refused, and
/// nobody else gets it; it opens again though connections of before are still being closed.
#[tokio::test]
async fn a_doors_port_is_its_own_while_it_is_shut() {
    let at = Port::hold().at();
    let door = Door::hold(at).unwrap();
    assert_eq!(door.at(), at);
    assert!(Door::hold(at).is_err(), "it is held");
    for _ in 0..3 {
        // Shut twice, or before it was ever open, it opens all the same.
        door.shuts();
        assert!(TcpStream::connect(at).is_err());
        assert!(TcpListener::bind(at).is_err(), "nobody takes it");
        let listener = door.opens().unwrap();
        let asked = TcpStream::connect(at).unwrap();
        let (answered, _) = listener.accept().await.unwrap();
        drop(answered);
        door.shuts();
        assert!(TcpStream::connect(at).is_err(), "its listener lives still");
        drop((listener, asked));
    }
}
