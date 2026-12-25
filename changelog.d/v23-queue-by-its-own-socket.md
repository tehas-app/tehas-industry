### Changes

- The workshop takes the queue of each factory of the chat on a socket of its own from systemd, which `industry workshop create` makes and which answers that factory's sessions alone. `industry-workshop queue` asks on it where it is there, and where it is not at the workshop's address, as before. On a workshop with the socket, a move of the queue at its address needs a window and, where people sign in, a person (tehas-app/tehas-interface#115).
