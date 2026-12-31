### Changes

- `industry read on` and `industry read confirm` count one end of a factory's read server once. systemd shows it for a moment with the next start counted already, and a server that would have started the second time could be said to have ended (tehas-app/tehas-industry#3401).
