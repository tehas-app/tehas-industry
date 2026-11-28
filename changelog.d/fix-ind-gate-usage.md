### Changes

- The usage of `industry millwright-gate` names every word the gate takes. The gate already accepted `factory answer <n> <choice> --by <login>`, `factory answer <n> --text - --by <login>` and `factory question <n>`, but the help never printed them, so a person of the help read them as refused. A new test asks the printed usage to name every literal word of the gate's parser, so the two cannot drift apart again.
