### Changes

- The Interface's program can know Caddy by the bridge's address and by the word that Caddy shares with the workshop, as the workshop does. In this release the workshop still answers people itself, so nothing changes for them (tehas-app/tehas-interface#116).
- `sudo industry doctor` says when Caddy and the workshop do not have one word, when Caddy's file does not send it or has a log that does not leave it out, and when there is no record that the two started with the files that stand there. The word gives no right (tehas-app/tehas-interface#116).

### Adopter action

- Have a proxy of your own send people to Caddy, at the bridge's address, and not to the workshop's container: all who come straight to the container from one address share one part of the places, and a name of another suffix than that of `[workshop] url` reads 404 there (`deploy/README.md`, "How Caddy names a visitor").
