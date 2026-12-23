### Changes

- For a person signed in through the Interface's program, signing out ends the framed views of that sign-in, and not those in the person's other browsers. In 2.2 signing out ended them everywhere. No call signs anybody in there yet (tehas-app/tehas-interface#115).
- When the code host refuses a person's token, all of that person's sign-ins through the Interface's program end (tehas-app/tehas-interface#115).
- Obeya's event stream has the header `X-Content-Type-Options: nosniff` (tehas-app/tehas-interface#115).
- The Interface's program can ask the workshop, on its local socket, for the one-use code of an annex's page, for a person signed in through it. The code is good for a minute, and only at that annex's door. Nobody holds a sign-in it could be asked for yet (tehas-app/tehas-interface#115).
