# The gateway's samples

What the gateway answers a caller, as `{status, body}`, written by
`crates/gateway/tests/it/samples.rs`. tehas-obeya copies them and reads
each through its own model client. Every sample is taken through the
route table's own serving (#2091): its accept loop and HTTP/1
connections, the same road a live caller takes. The serving takes the
connection's upgrade road too; no arm answers an upgrade ask, so such an
ask gets the very same answer the same request gets without it (#2182,
pinned in `../it/proxy.rs`).

The gateway passes a model server's answer on as it came, so most samples
are a fake model server's answer as the gateway sent it on:

- `gateway.stop.json`: text, `finish_reason` `stop`.
- `gateway.tools.string.json`: tool calls with their `arguments` as text.
- `gateway.tools.object.json`: tool calls with their `arguments` as an
  object, as some servers send them.
- `gateway.length.json`: an answer cut at `max_tokens`, `finish_reason`
  `length`.
- `gateway.no-usage.json`: an answer with no `usage`.
- `gateway.429.json`: a server's busy answer, passed on.
- `gateway.503.relayed.json`: a server's 503, passed on.
- `gateway.503.json`: the gateway's own 503, a pool with no model server.

A test fails when what it makes differs from the file here. When the change
is meant, write them again and copy them into tehas-obeya:

```
UPDATE_OBEYA_SAMPLES=1 cargo test -p gateway --test it -- samples::
```
