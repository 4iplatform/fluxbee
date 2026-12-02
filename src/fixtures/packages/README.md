# Package fixtures

Packages the tests read, which Fluxbee no longer ships:

- `plain-ed-1.json`, `plain-ed-2.json`: the plain ED's versions before an ED was born with its email
  and no connector (docs/digital-executive-v1.md §61). EDs born on them keep running, so SY.deploy
  still reads their kept copies.
- `email-imap-1.json`, `whatsapp-1.json`: connection packages of the channel IOs set aside on
  2026-12-01. SY.deploy's tests add connections to an ED with them; the new channel IOs bring their
  own packages.

The packages Fluxbee ships are in `packaging/solutions/`.
