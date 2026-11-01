# lang=bash

- `shellcheck -x` treats a sourced file and its caller as one program: name a new library's variables so they do not clash.
- In jq, `A + X as $r | B` parses as `(A + X) as $r | B`: bracket a binding inside an object built with `+`.
- A test that sends a signal can pass in CI and fail under `nohup`: bash cannot trap a signal ignored at its start.
- A shared test stub calls system tools by `command -p`: tests stub those same names on `PATH`.
- A value read before a settings load survives it; a trap's body is read at exit.
