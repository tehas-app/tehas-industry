### Changes

- An upgrade of industry leaves no empty program behind when the host loses its power. Each program, and the copy kept of the one before, is written beside its place and to the disk, and only then takes its place. The adapter's folder is written to the disk before it takes its place too. Until now a cut could leave `industry` itself empty, so that no command could go on with the upgrade.
- The manual names the command that mends such a program on a host that an earlier release was upgrading. The one that it gave before did not mend it: `sudo cp -p /usr/local/bin/industry.prev /usr/local/bin/industry`, with `-p`, does.
