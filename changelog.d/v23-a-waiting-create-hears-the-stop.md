### Fixes

- Ctrl-C, or a `kill` of the command, ends `sudo industry factory create <project>` within a second or two while it waits to ask the gateway or the code host again. Before, the create went on until its last try was over, which could take three minutes. It says `interrupted before: another try of ...`, exits 1 and has changed nothing on the machine.
