# TOMIGRATE

Set aside on 2026-12-01, by the operator's decision: the channel IO nodes as they were, their docs and
their scripts. They were test-grade, and none was finished as a product. They are kept to be looked
at later, not thrown away.

- **Not built:** no workspace names these crates. **Not tested,** and **not shipped:**
  `packaging/base-nodes.json` no longer lists them.
- **Never a reference for new work,** and not to be read by agents or review panels. A channel IO is
  written from zero on the IO skeleton ([docs/io/io-skeleton-v1.md](../docs/io/io-skeleton-v1.md)).
- **A node here is looked at only when the operator decides** to bring that channel back on the
  skeleton.

What is here:

- `nodes/io/`:
  - `io-api`, `io-imap`, `io-linkedhelper`, `io-sim`, `io-slack`, `io-wapp`;
  - `mail` (the crate `io-mail`);
  - `adapters/linked-helper`, LinkedHelper's adapter program;
  - `common-src/`, the four adapter configs `io-common` held for them;
  - the old workspace's `README.md`.
- `docs/`: their docs, the old IO spec (`io-nodes-spec.md`) and the old `docs/io` index.
- `scripts/`: their publish and test scripts.

**The live hives** keep the runtime versions already published, and no new version of them ships. The
Digital Executive's connection packages (`packaging/solutions/email-imap`, `packaging/solutions/whatsapp`)
still name io.imap and io.wapp. They are redone with the new channel IOs.
