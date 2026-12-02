# The gateway's route snapshots

What the gateway answers a caller per route arm, as `{status, headers,
body}`, written by `crates/gateway/tests/it/routes.rs`. These are the
gateway's own shapes: what it refuses, what a pool with no server or no
reachable server gets, and what one server's answer looks like as the
gateway sends it on. The model answers a relay streams are asserted in
`proxy.rs`; the files in `../samples/` are read back by tehas-obeya's
model client, these are not.

- `gateway.refuse.*`: the gateway's own 404s (a path that is not a pool's
  `/v1` path, a pool that is not there) and its 401s (no key, a key of
  another pool). All are refused before a model server is asked.
- `gateway.empty.pool.json`: the gateway's own 503, a pool with no model
  server.
- `gateway.all-closed.json`: the gateway's own 502, no server of the pool
  could be reached at all.
- `gateway.502.relayed.json` and `gateway.403.relayed.json`: the last
  server's answers, a plain-text 502 from a front proxy and a JSON 403,
  passed on as they came: status, `x-upstream` and body.
- `gateway.model.not-taken.json`: the gateway's own 404, no server of the
  pool takes the model. No call leaves.
- `gateway.models.fanout.json`: `GET models` of a pool whose servers name
  their models: each server's list cut to what it takes, the first entry
  winning for a model two servers list.
- `gateway.models.down.json`: the gateway's own 502 where no server
  answers its list.
- `gateway.forwarded.json`: what one forwarded call looks like at the
  model server: the caller's key become the pool's token, the caller's
  trace header kept, `accept-encoding` and `x-tehas-issue` dropped, the
  path, its query and the body sent under the server's `/v1`. `host` and
  `content-length` on that wire are hyper's client's own, not the
  caller's, so they are not asked of here.

A test fails when what it makes differs from the file here. When the
change is meant, write them again:

```
UPDATE_GATEWAY_ROUTE_SAMPLES=1 cargo test -p gateway --test it -- routes::
```
