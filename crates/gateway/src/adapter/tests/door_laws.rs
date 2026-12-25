//! The laws of the listener's door over loopback: a full door gives a new
//! connection the place of one that waits, never of one that is served.

use tokio::net::TcpSocket;

use super::*;

const ONE: [(&str, &str); 1] = [("a", "acme-web")];

/// Until `true_now` holds: the listener takes a connection some moments
/// after the client has it.
async fn until(what: &str, true_now: impl Fn() -> bool) {
    for _ in 0..2000 {
        if true_now() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("never: {what}");
}

/// `n` connections from the loopback address that ends in `last`, which
/// send nothing.
async fn silent(addr: SocketAddr, last: u8, n: usize) -> Vec<TcpStream> {
    let mut held = Vec::new();
    for _ in 0..n {
        let socket = TcpSocket::new_v4().unwrap();
        let from = Ipv4Addr::new(127, 0, 0, last);
        socket.bind(SocketAddr::new(from.into(), 0)).unwrap();
        held.push(socket.connect(addr).await.unwrap());
    }
    held
}

/// Whether the listener has closed `stream`.
async fn closed(stream: &mut TcpStream, limit: Duration) -> bool {
    let read = tokio::time::timeout(limit, stream.read(&mut [0])).await;
    matches!(read, Ok(Ok(0) | Err(_)))
}

async fn is_served(addr: SocketAddr, letter: &str) {
    let config = client(&[&version::TLS13], Some(letter), ALPN_H1);
    // Well within the time after which a silent one goes by itself.
    let got = tokio::time::timeout(HANDSHAKE / 2, send(addr, config, GOOD)).await;
    let got = got.expect("answered in time");
    let got = got.unwrap_or_else(|e| panic!("client {letter}: {e}"));
    assert!(got.starts_with("HTTP/1.1 503 "), "{got:.200}");
}

#[tokio::test]
async fn a_full_door_serves_a_new_connection_in_the_oldest_ones_place() {
    let door = Door::new(4);
    let run = start_behind(&ONE, Arc::clone(&door)).await;
    let mut held = silent(run.addr, 1, 4).await;
    until("four wait", || door.waiting() == (4, 0)).await;
    is_served(run.addr, "a").await;
    let [first, rest @ ..] = held.as_mut_slice() else {
        unreachable!()
    };
    assert!(closed(first, Duration::from_secs(10)).await);
    for one in rest {
        assert!(!closed(one, Duration::from_millis(20)).await);
    }
}

#[tokio::test]
async fn an_address_with_most_of_the_door_gives_its_own_place() {
    let door = Door::new(4);
    let run = start_behind(&ONE, Arc::clone(&door)).await;
    let mut own = silent(run.addr, 1, 1).await.remove(0);
    until("one waits", || door.waiting().0 == 1).await;
    let mut most = silent(run.addr, 2, 4).await;
    assert!(closed(&mut most[0], HANDSHAKE / 2).await);
    assert!(!closed(&mut own, Duration::from_millis(20)).await);
}

#[tokio::test]
async fn one_that_is_half_way_through_keeps_its_place_before_a_silent_one() {
    // No time of silence at all, so the test waits for none.
    let door = Door::with(2, Duration::ZERO);
    let run = start_behind(&ONE, Arc::clone(&door)).await;
    let mut half = silent(run.addr, 1, 1).await.remove(0);
    half.write_all(&[0x16, 0x03]).await.unwrap();
    until("one has begun", || door.waiting() == (1, 1)).await;
    let mut quiet = silent(run.addr, 1, 1).await.remove(0);
    until("both wait", || door.waiting() == (2, 1)).await;
    is_served(run.addr, "a").await;
    assert!(closed(&mut quiet, Duration::from_secs(10)).await);
    assert!(!closed(&mut half, Duration::from_millis(20)).await);
}

#[tokio::test]
async fn a_connection_past_its_handshake_is_never_closed_for_a_new_one() {
    let door = Door::new(2);
    let run = start_behind(&ONE, Arc::clone(&door)).await;
    let mut own = connect(run.addr).await;
    // Its first line is in, so only the longer time for the head runs.
    let (first, rest) = GOOD.split_at(GOOD.find("Host:").unwrap());
    own.write_all(first.as_bytes()).await.unwrap();
    until("one is known", || (door.open(), door.waiting().0) == (1, 0)).await;
    // One place is left, and each new one takes it from the one before.
    let mut held = silent(run.addr, 1, 8).await;
    let last = held.pop().unwrap();
    for one in &mut held {
        assert!(closed(one, Duration::from_secs(10)).await);
    }
    drop(last);
    until("one place is free", || door.open() == 1).await;
    // With both places known there is none to give: the new one is closed.
    let second = connect(run.addr).await;
    until("two are known", || {
        (door.open(), door.waiting().0) == (2, 0)
    })
    .await;
    let mut new = silent(run.addr, 1, 1).await.remove(0);
    assert!(closed(&mut new, Duration::from_secs(10)).await);
    drop(second);
    own.write_all(rest.as_bytes()).await.unwrap();
    let (got, _) = read_for(&mut own, Duration::from_secs(10)).await;
    assert!(got.starts_with("HTTP/1.1 503 "), "{got:.200}");
}

/// The factories and the rows of a gateway that has just started again all
/// connect at once, here from one address: sixty of them, and as many as
/// are fewer than half the places while another address holds every one.
/// With more than that one address may have the most, and gives its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_at_once_are_all_served() {
    let bind = [("a", "one"), ("b", "two"), ("c", "three")];
    for (each, taken) in [(12, 0), (11, DOOR_MAX)] {
        let door = Door::new(DOOR_MAX);
        let run = start_behind(&bind, Arc::clone(&door)).await;
        let rows = [("d", "0000000d", "row/d"), ("e", "0000000e", "row/e")];
        write_rows(&run.dir.join("rows.json"), &rows, &[]);
        run.live.refresh();
        let held = silent(run.addr, 2, taken).await;
        until("the others wait", || door.waiting().0 == taken).await;
        let mut at_once = tokio::task::JoinSet::new();
        for letter in ["a", "b", "c", "d", "e"].repeat(each) {
            at_once.spawn(async move {
                let request = match letter {
                    "d" | "e" => GOOD.replace("/v1/", "/v2/"),
                    _ => GOOD.to_owned(),
                };
                let config = client(&[&version::TLS13], Some(letter), ALPN_H1);
                send(run.addr, config, &request).await
            });
        }
        while let Some(got) = at_once.join_next().await {
            let got = got.unwrap().unwrap();
            assert!(got.starts_with("HTTP/1.1 "), "{got:.200}");
        }
        drop(held);
        until("every place is free", || door.open() == 0).await;
    }
}

#[tokio::test]
async fn a_place_comes_back_on_each_way_out() {
    let door = Door::new(2);
    let run = start_behind(&ONE, Arc::clone(&door)).await;
    let free = || door.open() == 0 && door.waiting() == (0, 0);
    // Served to its end.
    is_served(run.addr, "a").await;
    until("the served one's", free).await;
    // Gone before a byte, and half way through.
    drop(silent(run.addr, 1, 1).await);
    until("the silent one's", free).await;
    let mut half = silent(run.addr, 1, 1).await.remove(0);
    half.write_all(&[0x16, 0x03]).await.unwrap();
    until("one has begun", || door.waiting() == (1, 1)).await;
    drop(half);
    until("the half way one's", free).await;
    // No TLS at all, and a certificate that is not known.
    let mut plain = silent(run.addr, 1, 1).await.remove(0);
    plain.write_all(GOOD.as_bytes()).await.unwrap();
    until("the plain one's", free).await;
    let unknown = client(&[&version::TLS13], Some("c"), ALPN_H1);
    refused_in_handshake(&send(run.addr, unknown, GOOD).await);
    until("the refused one's", free).await;
    // Given to a new one.
    drop(silent(run.addr, 1, 5).await);
    until("the given ones'", free).await;
}

/// The clock stands until nothing else is left to do, and then goes to the
/// end of the time a handshake has.
#[tokio::test(start_paused = true)]
async fn a_handshake_past_its_time_gives_its_place_back() {
    let door = Door::new(2);
    let run = start_behind(&ONE, Arc::clone(&door)).await;
    let mut quiet = silent(run.addr, 1, 1).await.remove(0);
    until("it waits", || door.waiting() == (1, 0)).await;
    let from = tokio::time::Instant::now();
    assert!(closed(&mut quiet, 2 * HANDSHAKE).await);
    assert!(from.elapsed() >= HANDSHAKE / 2, "{:?}", from.elapsed());
    until("its place is free", || door.open() == 0).await;
}
