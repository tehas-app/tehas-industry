### tehas read and tehas read-cert and tehas read-key

Building ([read-interface](#read-interface)). The statuses they keep for the
release that ships it. They are the same while `TEHAS_READ_SERVER` is off:

| Status | When |
| --- | --- |
| 0 | Done; also a key that is not there to remove, and a certificate that is served already |
| 1 | A file could not be read or written, also the answer itself, a pin fits no waiting certificate, or `read-key make` finds the keys closed |
| 64 | A bad argument |
| 75 | Another command held the lock of the folder for too long; nothing was written, and the same command may pass later. `read-key remove --all` alone has done something: it takes the list of keys away without the lock, says whether that shut every key, and is to be run again |
| 78 | The home of tehas is not named, or the command is not built yet |

