# The model gateway: LiteLLM checked, and a recommendation

2026-10-17. The spec leaves the gateway to the builder: LiteLLM's proxy or
a small one of our own, "after checking that the chosen one passes busy
answers through untouched and counts streamed usage" (industry spec, "Build
or reuse"). This is that check. Nothing is built yet.

**Recommendation: our own proxy, in Rust, in this workspace.** LiteLLM
breaks the agent's retry: it drops `Retry-After` from a 429. It also
rewrites error bodies and stream chunks, and counts made-up tokens for a
request whose usage it could not read. Every one of these goes against the
spec's "What it must not change" or "Counting". I found no setting that
turns them off.

## How it was checked

LiteLLM 1.105.1, both from PyPI and in its own image
(`ghcr.io/berriai/litellm-database:main-stable`, which reports 1.105.1),
with Postgres 16 for keys and spend. In front of it, `upstream.py`: a fake
OpenAI-compatible server. The model name picks its answer:

| Model | Answer |
| --- | --- |
| `busy429` | 429, `Retry-After: 7`, `{"error":{"message":"slots busy","type":"server_busy"}}` |
| `busy503` | 503, `Retry-After: 3`, the same shape |
| `chat` | 200 with `usage` (11 in, 3 out, 5 cached); streamed, three chunks one second apart, and a usage chunk when `stream_options.include_usage` is set |
| `nousage` | as `chat`, but its stream never reports usage |

`config.yaml` is the LiteLLM configuration used. The upstream key and the
master key were throwaway values in the environment. One virtual key stood
for factory A.

## What LiteLLM does

| What the spec needs | LiteLLM | |
| --- | --- | --- |
| 429 and 503 reach the agent | The status code is kept. | yes |
| No retries, no queueing | **By default it retries**: one 429 reached the server 4 times, one 503 3 times. With `num_retries: 0` in both `litellm_settings` and `router_settings` it sends one request. | only if configured |
| `Retry-After` reaches the agent | **Dropped.** The server's headers come back renamed, `llm_provider-retry-after: 7`, and there is no `Retry-After`. pi-rukas waits out `retry-after` on a 429 (its `test-retry-config-check`), so this breaks the retry decided on tehas#215. | **no** |
| The error body unchanged | **Rewritten**: `"litellm.RateLimitError: RateLimitError: OpenAIException - slots busy\n\nLiteLLM: model group 'busy429' failed..."`, `type` changed from the server's to `throttling_error` (429) or `internal_server_error` (503), `code` a string. tehas#215 was diagnosed from that body (`"no free slot ... within 20s"`). | **no** |
| Streaming not buffered | Chunks arrive one second apart, as sent. | yes |
| The stream unchanged | **Re-serialised**: `created` replaced, `finish_reason: null` removed, `role` added. The usage chunk's `choices: []` became `[{"index":0,"delta":{}}]`. | **no** |
| Ask for usage when the request did not | Adds `stream_options.include_usage` upstream and strips the usage chunk from a client that did not ask. | yes |
| Streamed usage counted per key, with cached tokens | Yes, in its daily tables (`LiteLLM_DailyUserSpend` and others): three `chat` requests, two of them streamed, gave 33 in, 9 out, 15 cached. **Not** in its per-request log (`LiteLLM_SpendLogs`): the streamed requests never appeared there, in either install, after several minutes. | partly |
| Totals per hour | Its tables are per day. Per hour would need the per-request log, which misses streams. | **no** |
| Usage that cannot be read is counted as such | **Estimated with a tokenizer and counted as a success**: the `nousage` stream was recorded as 16 in, 3 out, indistinguishable from a real count. | **no** |
| A busy answer counts no tokens | Counted as a failed request **with 8 estimated input tokens**. | **no** |

Also against it: it needs Python, Prisma and Postgres, and brings an admin
UI and much else we would not use. One endpoint per pool
(`/<pool>/v1`) would mean one LiteLLM per pool or a naming scheme on
models.

## What our own proxy is

Small and only what the spec asks:

- One endpoint per pool, `/<pool>/v1/...`, forwarding to the pool's model
  servers in order (the failover the spec moves into the gateway). It
  fails over only when a server cannot be reached; a 429 or 503 is an
  answer and goes back to the agent.
- **Status, headers and body passed through as bytes**, apart from the
  hop-by-hop headers and the key: the factory's gateway key is replaced
  with the pool's real model token, which lives only in industry's secrets.
- **Streams passed through chunk by chunk**, unbuffered, while the proxy
  reads the SSE lines on the side for the final `usage`. When the request
  did not ask for usage, the proxy adds `stream_options.include_usage` and
  removes only that one usage chunk from what the agent receives. Every
  other byte is the server's.
- **Counting**: one record per request (time, factory from its key, pool,
  model, status, input, output and cached tokens, or `usage: unknown`
  with a `reason`: `gone`, `too_big`, `no_usage` or `broken`), no prompts
  or answers. Totals per hour and per day from those records.
  Where they are stored (an append-only file on one machine, or SQLite) is
  decided when the counting is built.
- `/v1/cluster` passed through read-only for the energy panel, so a factory
  behind the gateway needs no `TEHAS_ENERGY_URL`. (Retired in 2.0, when
  energy use left tehas core: see the contract's "Changed in 2.0".)
- Built on hyper and tokio, tested against a fake server like
  `upstream.py`, with each row of the table above as a test.

Per-key budgets (spec, "Limits, later") then stay industry's: the counts
feed the allowance, as the spec wants. LiteLLM's own budgets would refuse
requests mid-cycle, which the spec leaves to a later decision.

## Running the check again

```
uv venv --python 3.12 .venv && uv pip install --python .venv/bin/python 'litellm[proxy]'
python3 -I upstream.py 18901 upstream.log &
UPSTREAM_KEY=x LITELLM_MASTER_KEY=sk-x .venv/bin/litellm --config config.yaml --port 18900
```

Counting per key needs Postgres and `DATABASE_URL`. The PyPI install also
needs `prisma generate`, and was unreliable there; LiteLLM's image is
simpler.
