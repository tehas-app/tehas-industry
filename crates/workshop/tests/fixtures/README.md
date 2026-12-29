# The workshop's route snapshots

`route-snapshots.json` holds what the workshop answers a program at its
doors: one record per case, `{name, status, headers, body}`, written by the
dump of `crates/workshop/tests/it/route_snapshots.rs`
(`SNAP_DUMP=1 cargo test -p workshop --test it route_snapshots --
--ignored --nocapture`, keeping the `{`-lines as a JSON array). It has every
public route of the port for the annexes and the senders and of
`/v1/public`, and a person's data and presses on the program's socket. A
route that changes its status, a header or its body fails the test until the
change is meant and the fixture is written again, and so does a public route
that comes or goes with no case. The pages, the files and the sign-in are
recorded in the Interface's repository.

The relay (`industry-workshop relay`, the key-holder in front of the
model gateway) passes a gateway's answer on as it came; its GET and POST
pass-throughs and the 502 of a gone gateway are pinned as inline asserts
in `crates/workshop/tests/it/route_snapshots.rs`, through the Relay
server the workshop's relay command runs. Two arms carry no case there:
the 502s of a gateway that "did not answer in time" or has "no host"
answer the same way as the gone one. What the relay refuses, its 400s and
its 404, has its cases beside the code, in
`crates/workshop-sessions/tests/it/relay.rs`.

# The frozen pages

`pages-frozen.json` holds the whole HTML of every page and panel for fixed
inputs, and each served file's type, cache rule, sites and sha256. It is written by the dump of
`crates/workshop/tests/it/pages_frozen.rs`, which says how and when, and it
is the proof that moving the pages' drawing to the Interface's crates
changes no byte (tehas-app/tehas-interface#20). The HTML is a list of
lines, and industry's version in it is written `{version}`.

# The program's answers

`program/` holds what the Interface's program answers over this workshop, a
file for each test that asks it: under `asked` each question with its answers
in their order, by the hash of each, and under `said` the answers. They are
written and compared by `crates/workshop/tests/it/inside_recorded.rs`, which
says what stands there whole, what has a mark in its place and how they are
written anew. A page is not among them, for the pages are the Interface's.
One file is of the workshop's own socket, `each_read_of_the_socket.json`: every
`GET` that its router has, asked by `inside_calls.rs`.

# The inputs

The other fixtures here (`status.json`, `usage.json`, `waits.json`,
`liveness-beat.json`) feed the rig of these
and other workshop tests with what a factory's side would send.
