# sy-common

`sy-common` (`nodes/sy/common`) is the library of the SY services that were IO nodes until the SY
move: SY.cloud, SY.web and SY.blob (docs/io-to-sy-v1.md). It was `io-common`, and moved with them;
an SY service in a crate of its own takes its shared code from here (nodes/README.md).

What it holds (at the move, 2026-12-02; the SY move's part 2 trims it to what SY services need):

- **Their config contracts** (`io_adapter_config`, and one module for each of the three nodes).
- **Their control plane** (`io_control_plane` and its bootstrap, logging, metrics and store).
- **Identity:** lookups in identity's shared memory, and an ILK's provisioning.
- **The frontdesk's handoff** (`frontdesk_contract`, `frontdesk_gate`).
- **A user message's building** (`router_message`).
- **The response envelope** in `meta.context` (`io_context`).

**A channel IO never depends on it** (`scripts/check_io_skeleton.py`): every channel IO is written
from zero on the IO skeleton (docs/io/io-skeleton-v1.md). The pieces only the old channel IOs used were set aside in
`TOMIGRATE/` on 2026-12-01, with this library's old spec: the inbound processor, the relay,
duplicates, files to blobs, the person an IO carries, the connection's state, and the Slack and
WhatsApp contexts.
