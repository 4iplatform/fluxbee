# io-common

`io-common` (`nodes/io/common`) is the library of the system IO nodes: io.cloud, io.blob and io.web.
They become SY nodes, and the library moves with them ([io-family-v1](io-family-v1.md) §5).

What it holds (2026-12-01):

- **Their config contracts** (`io_adapter_config`, and one module for each of the three nodes).
- **Their control plane** (`io_control_plane` and its bootstrap, logging, metrics and store).
- **Identity:** lookups in identity's shared memory, and an ILK's provisioning.
- **The frontdesk's handoff** (`frontdesk_contract`, `frontdesk_gate`).
- **A user message's building** (`router_message`).
- **The response envelope** in `meta.context` (`io_context`).

**A channel IO never depends on it.** Every channel IO is written from zero on the IO skeleton
([io-skeleton-v1](io-skeleton-v1.md)). The pieces only the old channel IOs used were set aside in
`TOMIGRATE/` on 2026-12-01, with this library's old spec: the inbound processor, the relay,
duplicates, files to blobs, the person an IO carries, the connection's state, and the Slack and
WhatsApp contexts.
