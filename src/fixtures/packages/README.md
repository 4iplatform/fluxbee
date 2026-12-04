# Package fixtures

Packages the tests read, which Fluxbee does not ship:

- `email-imap-1.json`: the email connection of the channel IO set aside on 2026-12-01. SY.deploy's
  tests add a connection to an ED with it, and the package checks read it as a connection. It goes
  when io.imap brings its own package.

The packages Fluxbee ships are in `packaging/solutions/`.
