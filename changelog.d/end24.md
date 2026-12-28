### Changes

- `industry-workshop serve` that systemd hands no sockets answers nobody: it ends with 78 and names `sudo industry workshop create`. In 2.3 it answered people itself. `sudo industry workshop create` hands them over, so nothing is to be done where it went through.
- `industry-workshop queue` asks on the factory's own socket alone. Where that is not there it ends with 78 and asks nobody. At the address where people are answered nobody reads or moves a queue without a sign-in, and that holds for a caller in the container too.
- When `sudo industry upgrade` back to an older release is cut off after it took the Interface's program out of the container, nobody is answered until the `workshop create` of that release has gone through, and a boot does not change that. Run `sudo industry workshop create`.
