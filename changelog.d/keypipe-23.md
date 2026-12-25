### Changes

- The private key of the adapter's App goes to a factory's machine through a pipe, at `industry factory create` and at `industry factory upgrade`: no temporary file of the host holds it. The machine takes a new key only when all of it has come, and keeps the one it had until then.
