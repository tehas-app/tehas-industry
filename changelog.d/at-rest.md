### Changes

- An upgrade, a stop, a drain, an adopt and a create that restarts the systemd manager of the factory's user look on the machine too whether a cycle runs, as root and of every user, and do not go by the factory alone. While the machine shows one, `industry factory drain` and the drain of an upgrade go on waiting, for half an hour at most as before. The others stop, name the issue and say what to do. No answer stops them too, with the reason. A machine that is off is not asked.
- An upgrade looks once more after its archive, before it moves the factory.
- So do `industry factory stop`, `drain`, `destroy` and that `create` where a factory says that it never came up: one at work that lost its health file says the same, and so does one that works as another user than `[backend] user` names. A machine whose create was cut half way is stopped and destroyed as before.
- Where the machine has no user of the name in `[backend] user`, `industry factory stop`, `drain` and `destroy` refuse as before, and now say why and what to do: put the name right, or, where a create was cut before it made the user and the machine is to go, stop it by hand and then destroy it.
- Where a factory is not drained and names no cycle, `industry factory drain`, `stop` and `create` say that it cannot say yet which cycles run, and why that may be: a poll that holds the lock, a cycle that ended without its record, or a folder of its cycles or a state store that cannot be read. `tehas drain` on the factory names the next step. They said before that a poll runs. How long they wait is as before.
- The line that stops a machine by hand names the project of `[backend] project`.
- A planning turn is not waited for, by a drain or by anything else here: a stop or an upgrade can end one that is under way, as before.
- What the machine shows are the units `tehas-cycle@` alone. A cycle that a person typed in a shell has none: only `tehas drain` on the factory sees it.
