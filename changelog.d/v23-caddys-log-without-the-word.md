### Changes

- Caddy's log leaves out the word that Caddy shares with the workshop, and nothing else. The first `workshop create` of this release, which `industry upgrade` runs, makes the word anew by itself (tehas-app/tehas-interface#116).
- On a host whose Caddy sends the word already, the first upgrade to this release starts the workshop twice, once to take the old word away and once with the new one, so somebody who signs in between the two has to sign in again. Until the upgrade is through, and where `names` and `[workshop] url` have different suffixes, the pages opened under `names` read 404.
