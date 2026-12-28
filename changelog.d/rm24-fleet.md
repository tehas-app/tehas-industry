### Changes

- The release does not carry `industry-fleet` any more, the program for an operator's laptop. `industry upgrade` moves a host and `industry factory upgrade` a factory, as before. `industry fleet unlock` and `industry fleet status` are still taken until 3.0: they do nothing, say so in one line and end with 0. An `industry-fleet` that is still on a laptop does not show that line. A `[fleet]` in `industry.toml` is ignored whatever it holds, but a value that looks like a secret is still refused. `industry settings check` names it once.
- An upgrade changes no `industry-fleet` that a person put on a host and nothing in `/var/lib/industry/state/fleet`. `industry init` does not make that folder any more.

### Adopter action

- Take `industry fleet` out of your scripts. Take `[fleet]` out of `industry.toml` once no host that shares the settings repository runs industry 2.3. On a laptop, delete `industry-fleet` and its keys in `~/.config/industry-fleet`. On a host that does not go back to 2.3, `/var/lib/industry/state/fleet` can be deleted by hand.
