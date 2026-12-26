### Changes

- The workshop's relay to the gateway answers 400 to a request whose target is no path, to a `CONNECT` and to a `TRACE`. It passes on no header that `Connection` names.
