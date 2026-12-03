# IO

**The rule:** every channel IO node is built on the IO skeleton
([io-skeleton-v1.md](io-skeleton-v1.md)), and the guard `scripts/check_io_skeleton.py` holds it in CI.
How to write one: [nodes/io/README.md](../../nodes/io/README.md).

- [io-skeleton-v1.md](io-skeleton-v1.md): the spec of an IO node: what it writes, what the IO skeleton
  does for it, and how the IO crates are laid out.
- [io-family-v1.md](io-family-v1.md): the IO talk: what an IO is, and what Fluxbee asks of every IO.
- [sy-common](../../nodes/sy/common/README.md): the library of the SY services that were IO nodes (SY.cloud, SY.web,
  SY.blob), `io-common` until the SY move (docs/io-to-sy-v1.md).
- [io-web.md](io-web.md): IO.web, the motherbee's web node behind the edge.

## The channel IOs, set aside

On 2026-12-01 the operator set aside every channel IO node in `TOMIGRATE/`, at the repository's root:
io.api, io.imap, io.linkedhelper, io.sim, io.slack and io.wapp, the mail family crate, and their docs
and scripts. They were test-grade, and none was finished as a product. They are not built, not
tested and not shipped. They are never a reference for new work: a channel IO is written from zero
on the IO skeleton.

io.cloud, io.blob and io.web stay in `nodes/io`. They are system nodes, and will become SY nodes.
