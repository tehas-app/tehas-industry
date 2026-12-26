### Changes

- The gateway answers 400 to a `TRACE` and a `CONNECT` under a pool's `/v1`. Of a call's headers it no longer passes on `Cookie`, `Forwarded`, `Max-Forwards`, `Path-Info`, `Script-Name`, `Via`, `X-Envoy-Original-*`, `X-Forwarded`, `X-Forwarded-*`, `X-Host`, `X-HTTP-Host-Override`, `X-HTTP-Method`, `X-HTTP-Method-Override`, `X-Method-Override`, `X-Original-*`, `X-Override-URL`, `X-Real-IP` and `X-Rewrite-URL`, spelled with `-` or with `_`, nor those the call's `Connection` names.
- The gateway no longer passes on a call's `X-Api-Key` or `Api-Key`, spelled with `-` or with `_`, whose value is the gateway key the call came with, bare or after `Bearer `. Any other value of these two goes on as it came.
- The gateway no longer passes on `Accept-Encoding` spelled with `_`, as with `-` before. Every other header of a call goes on as before.
