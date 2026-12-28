### Changes

- `industry-workshop serve` that systemd hands no sockets answers nobody: it ends with 78 and names `sudo industry workshop create`. In 2.3 it answered people itself. `sudo industry workshop create` hands them over, so nothing is to be done where it went through.
- `industry-workshop queue` asks on the factory's own socket alone. Where that is not there it ends with 78 and asks nobody. At the address where people are answered nobody reads or moves a queue without a sign-in, and that holds for a caller in the container too.
- When `sudo industry upgrade` back to an older release is cut off after it took the Interface's program out of the container, nobody is answered until the `workshop create` of that release has put its workshop in place, and a boot does not change that. Run `sudo industry workshop create`.

### Adopter action

- This concerns a host with a `[workshop]`, and only where the last `sudo industry workshop create` did not go through, for one after an upgrade that was cut off. `sudo industry upgrade` runs that command itself. On such a host run `sudo industry workshop create`.
- To see that it worked: `sudo industry doctor` has no line that says `nobody answers people`, and the workshop's page opens in a browser.
- If a script of yours asks for a queue at the address where people are answered, without a sign-in: it gets 401 now. In a chat, `industry-workshop queue` asks on the factory's own socket.
