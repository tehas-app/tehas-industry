### Fixes

- The host's disk guard no longer fails every minute while a factory's machine is stopped, also by `sudo industry factory stop <project>`. It says `<project>: its machine is stopped: it was asked nothing`, counts what the machine holds of the disk, guards the other factories as before, and `industry-disk.service` ends well when all else was read and no clean failed. A clean that the factory owes waits until its machine runs, and with every machine stopped the prune step waits for the first that runs. A machine that runs and does not answer is still a failure.
