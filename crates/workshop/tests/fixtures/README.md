# The workshop's route snapshots

`route-snapshots.json` holds what every route of the workshop server
answers today: one record per case, `{name, status, headers, body}`,
written by the dump of `crates/workshop/tests/it/route_snapshots.rs`
(`SNAP_DUMP=1 cargo test -p workshop --test it route_snapshots --
--ignored --nocapture`, keeping the `{`-lines as a JSON array). It is the
oracle for the move of that server to another HTTP framework
(tehas-industry#2090): a route that changes its status, its
meaning-carrying headers or its body fails the test until the change is
meant and the fixture is written again.

The relay (`industry-workshop relay`, the key-holder in front of the
model gateway) passes a gateway's answer on as it came; its GET and POST
pass-throughs and the 502 of a gone gateway are pinned as inline asserts
in `crates/workshop/tests/it/route_snapshots.rs`, through the Relay
server the workshop's relay command runs. Three arms carry no case: the
400 "not a path the gateway can take" is the request builder's own
error, which nothing hyper admits as a request can make, the same
narrowing as the gateway's forwarder in #2116; and the 502s of a gateway
that "did not answer in time" or has "no host" answer the same way as
the gone one and have no case. The relay's own answers beside the code
stay in `crates/workshop-sessions/tests/it/relay.rs`.

# The frozen pages

`pages-frozen.json` holds the whole HTML of every page and panel for fixed
inputs, each served file's type, cache rule, sites and sha256, and the
achievement cards built from `achievements-panel.json` and from the test's
own reads. It is written by the dump of
`crates/workshop/tests/it/pages_frozen.rs`, which says how and when, and it
is the proof that moving the pages' drawing to the Interface's crates
changes no byte (tehas-app/tehas-interface#20). The HTML is a list of
lines, and industry's version in it is written `{version}`.

# The inputs

The other fixtures here (`status.json`, `usage.json`, `waits.json`,
`liveness-beat.json`, `achievements-panel.json`) feed the rig of these
and other workshop tests with what a factory's side would send.
