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
arms are pinned by the same file's pass-through cases. One arm of the
relay carries no case because no setup reaches it: the 400 "not a path
the gateway can take" is the request builder's own error, which nothing
hyper admits as a request can make, the same narrowing as the gateway's
forwarder in #2116. The relay's own answers beside the code stay in
`crates/workshop-sessions/tests/it/relay.rs`.

The other fixtures here (`status.json`, `usage.json`, `waits.json`,
`liveness-beat.json`, `achievements-panel.json`) feed the rig of these
and other workshop tests with what a factory's side would send.
