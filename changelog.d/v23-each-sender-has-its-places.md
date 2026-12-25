### Changes

- Where the annexes and the senders have a port of their own, all the senders together may have 16 calls open there, and one sender 8 of them, so one alone cannot take the places of the others. A sender's connection is closed after its answer, so only calls that are open count. This holds once that port is open; this release opens no such port (tehas-app/tehas-interface#116).
