### Changes

- `industry factory upgrade` says what switches a factory's plugins on again when it stops with them off. On the way to a newer release that is `sudo industry factory create <project>`, and then an undrain, which is left out where a person had drained the factory before; on the way back to an older one it is the upgrade with its `--tag`.
- `industry factory upgrade --tag` goes on where the only change in `factory.toml` that is not committed is that tag, as an upgrade that stopped leaves it. Any other change there still stops it with exit 78 before anything is written.
