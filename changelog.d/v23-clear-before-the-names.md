### Changes

- `industry workshop create` takes the Interface's program out of the workshop's container before it writes the proxy's names, where this release has the workshop answer people. A container that is stopped starts first, and one that does not start ends the run before the names are written, not after. A run that ends before Caddy has restarted leaves the restart to the next one. Where the program was taken out and a later step fails, the error says that the workshop is stopped until a run goes through; `industry upgrade` says it too (tehas-app/tehas-interface#116).
