### Changes

- `industry workshop create`, `industry annex apply`, `industry upgrade` and `industry secrets unset` of a secret the workshop may have no longer change the workshop's container at the same time. The second one ends with 1 before it changes anything, and names the run that is at work. A refused `secrets unset` leaves the key as it is: run it again when that run has ended. A 2.2 release does not take part (tehas-app/tehas-interface#116).
- `industry workshop create` and `industry annex apply` read the secrets when they have the container, so a key that was unset before is not written there again (tehas-app/tehas-industry#3287).
- The `workshop create` that `industry upgrade` starts waits for its turn, 30 minutes at most. When it does not get one, the upgrade ends with an error that names the command to run (tehas-app/tehas-interface#116).
- `industry secrets set` says when the workshop keeps the value it has, and what gives it the new one (tehas-app/tehas-interface#116).
- One `industry upgrade` runs at a time on a host. A second one ends with 1 before it changes anything, and names the process of the first (tehas-app/tehas-interface#116).
- `industry init` waits for a `workshop create`, an `annex apply`, an upgrade or a `secrets unset` at work before it writes Caddy's names, 30 minutes at most, and says for which one (tehas-app/tehas-interface#116).
