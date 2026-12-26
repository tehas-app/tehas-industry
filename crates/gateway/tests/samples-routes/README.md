# The gateway's route snapshots

What the gateway answers a caller per route arm, as `{status, headers,
body}`, written by `crates/gateway/tests/it/routes.rs`. These are the
gateway's own shapes: what it refuses, what a pool with no server or no
reachable server gets, and what one server's answer looks like as the
gateway sends it on. The model answers a relay streams are asserted in
`proxy.rs`; the files in `../samples/` are read back by tehas-obeya's
model client, these are not.

- `gateway.refuse.*`: the gateway's own 404s (a path that is not a pool's
  `/v1` path, a pool that is not there), its 401s (no key, a key of
  another pool) and its 400s, for what stands after `/v1/` and is no plain
  path and for a TRACE or a CONNECT. All are refused before a model server
  is asked.
- `gateway.empty.pool.json`: the gateway's own 503, a pool with no model
  server.
- `gateway.all-closed.json`: the gateway's own 502, no server of the pool
  could be reached at all.
- `gateway.502.relayed.json`, `gateway.403.relayed.json` and
  `gateway.429.relayed.json`: the last server's answers, a plain-text 502
  from a front proxy, a JSON 403 and a busy 429, passed on as they came:
  status, `x-upstream`, `retry-after` and body. The 429 is the one sample
  whose Retry-After is not null.
- `gateway.fallthrough.json`: a pool of two servers where the first
  answers 502: the request reached no model, so the second serves it. The
  sample is the caller's answer, the second server's 200; the first
  server's 502 never leaves the gateway.
- `gateway.brokeoff.json`: a server that takes the connection and breaks
  the answer before any head: the gateway's own 502, which says the
  request may have run, so no next server is tried.
- `gateway.head-timeout.json`: a server that never sends a head: when the
  head limit falls, the gateway's own 502, one record, no next server.
- `gateway.400.cannot-forward.json`: the gateway's other 400, the request
  builder refusing the call before it left: `proxy.rs` answers it where
  the connection task used to panic. No `Config::parse` answer reaches
  it, so the test sets a URL the parse refuses on a parsed config. No
  call leaves.
- `gateway.413.json`: a body past the bound: the gateway's own 413, with
  the whole body it refused. No call leaves; `proxy.rs` asserts the
  status, here the body is kept too.
- `gateway.model.not-taken.json`: the gateway's own 404, no server of the
  pool takes the model. No call leaves.
- `gateway.models.fanout.json`: `GET models` of a pool whose servers name
  their models: each server's list cut to what it takes, the first entry
  winning for a model two servers list.
- `gateway.models.passthrough.json`: `GET models` of a pool whose servers
  name no models: the pool does not route by model, so the call is
  forwarded whole and the server's own list comes back as it came.
- `gateway.models.down.json`: the gateway's own 502 where no server
  answers its list.
- `gateway.models.refused-url.json`: `GET models` of a pool where one
  server's URL is one the request builder refuses: that server is not
  asked, as one that does not answer, and the other server's list is the
  answer (#2126).
- `gateway.forwarded.json`: what one forwarded call looks like at the
  model server: the caller's key become the pool's token, the caller's
  trace header kept, `accept-encoding` and `x-tehas-issue` dropped, the
  path, its query and the body sent under the server's `/v1`. `host` and
  `content-length` on that wire are hyper's client's own, not the
  caller's, so they are not asked of here.
- `gateway.head.*`: what HEAD answers today, kept before the request
  path moves (#2091). A HEAD the table or the key check refuses is
  refused as every verb is; a HEAD past them reaches the model server
  verbatim, and the models fan-out does not take it: the caller gets a
  relay call's answer, which hyper strips of its body.
- `gateway.limit.*`: the body limit as the route's layer (#2091). The
  bound sits past the gate's shape, pool, key and path checks, which answer
  oversized calls with their own refusal and never read the body: a call
  with no key keeps its 401 and another pool's key its 401, an off-path
  call and a pool that is not there keep their 404. Past them the
  bound takes any verb: a `PUT` is refused as a `POST` is, the models
  call is refused before the fan-out or the relay, and a pool with no
  server gets the 413 before its 503.

The 400 "cannot forward this request" of `handle` keeps its sample now,
made by setting on a parsed config a server URL `Config::parse` refuses
today, such as a path holding `<`: the arm is the backstop for a request
the builder itself refuses, where the connection task used to panic
(#2119). The 502 "the model server's token cannot be sent" carries no
sample: no setup reaches it, as it needs a token that `config` would
accept, while `config` accepts only what a header value can hold.

A test fails when what it makes differs from the file here. When the
change is meant, write them again:

```
UPDATE_GATEWAY_ROUTE_SAMPLES=1 cargo test -p gateway --test it -- routes::
```
