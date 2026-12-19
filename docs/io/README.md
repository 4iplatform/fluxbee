# IO

**What an IO carries into Fluxbee changes** with [the ICH and a person's identifiers](../ich-and-identifiers-v1.md)
(decided 2026-12-19, built in four stages): an ICH is only the channel a node connects, a message's fields
carry no address, and the way back lives in the node's index. Until its stages are live, the pages below
describe the code as it runs.

**The rule:** every channel IO node is built on the IO skeleton
([io-skeleton-v1.md](io-skeleton-v1.md)), and the guard `scripts/check_io_skeleton.py` holds it in CI.
How to write one: [nodes/io/README.md](../../nodes/io/README.md). Its name says what it does, then
its provider or technology: `io.email.imap`, `io.email.gmail` ([io-skeleton-v1.md](io-skeleton-v1.md)
R8).

- [io-skeleton-v1.md](io-skeleton-v1.md): the spec of an IO node: what it writes, what the IO skeleton
  does for it, and how the IO crates are laid out.
- [io-skeleton-v1-stage-2.md](io-skeleton-v1-stage-2.md): the skeleton's close before the first
  channel IO: whole messages, an IO's own data, writing first, who may make an IO send, a credential
  not there yet, and the AI SDK's part.
- [io-family-v1.md](io-family-v1.md): the IO talk: what an IO is, and what Fluxbee asks of every IO.
- [io-email-imap-v1.md](io-email-imap-v1.md): the first channel IO, an ED's mailbox over IMAP and
  SMTP, live: how it works, what was checked and what is left for later.
- [io-email-threads-v1.md](io-email-threads-v1.md): each mail in its conversation, by an index the
  node keeps (its `threads.db`), live since 0.1.201.
- [io-slack-v1.md](io-slack-v1.md): the Slack IO's talk, 2026-12-14 to 2026-12-16: one IO per ED,
  each ED with its own Slack agent app; what was decided, Slack's facts, Fluxbee's side, and what
  has to be built. Its stage 1, the app connected with no messages yet, is live in 0.1.219; stages 2
  and 3 wait for the ICH revamp.

The motherbee's web node, Fluxbee Cloud's door and the public blobs' curator are SY services, not
IO nodes ([io-to-sy-v1](../io-to-sy-v1.md)): [SY.web](../nodes/sy-web.md),
[SY.cloud](../nodes/sy-cloud.md) and [SY.blob](../nodes/sy-blob.md), on the library
[sy-common](../../nodes/sy/common/README.md). A channel IO never depends on sy-common.

## The channel IOs, set aside

On 2026-12-01 the operator set aside every channel IO node in `TOMIGRATE/`, at the repository's root:
io.api, io.imap, io.linkedhelper, io.sim, io.slack and io.wapp, the mail family crate, and their docs
and scripts. They were test-grade, and none was finished as a product. They are not built, not
tested and not shipped. They are never a reference for new work: a channel IO is written from zero
on the IO skeleton.
