### Changes

- With Incus 7.8, a command that industry runs in a machine that is stopped or not there is read as Incus's own refusal: industry says that the machine is not running or not found, and does not take Incus's exit 255 for the answer of the command. A command in the machine that ends with 255 itself is still read as its own answer.
- `industry doctor`, and the check that `industry init` and `industry upgrade` end with, say that nobody answers people where the settings have a workshop and its container is stopped or not there, with every version of Incus, and name the command that starts or makes it: `sudo industry workshop create`. The check's last line then points to that, and is not `the check passed` alone. It fails nothing.
- `industry workshop create` says at its start, also over a container that is stopped or not there, that annexes and senders get no answer until the workshop has started, where Caddy sends them to it already.
